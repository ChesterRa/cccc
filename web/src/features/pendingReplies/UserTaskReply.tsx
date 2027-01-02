import { useEffect, useId, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { AttachFilesButton } from "../../components/AttachFilesButton";
import { RefreshIcon, SendIcon } from "../../components/Icons";
import { LcdSpinner } from "../../components/LcdSpinner";
import { MessageBubble } from "../../components/MessageBubble";
import { Button } from "../../components/ui/button";
import { IconButton } from "../../components/ui/icon-button";
import { Textarea } from "../../components/ui/textarea";
import {
  formatAttachmentsTooLargeError,
  formatFolderAttachmentsError,
  partitionAttachments,
} from "../../hooks/useDragDrop";
import { useGrowingTextarea } from "../../hooks/useGrowingTextarea";
import { ComposerFileTray } from "../../pages/chat/ComposerFileTray";
import { sendMessage } from "../../services/api/context";
import { isComposerSendKeystroke, useComposerSendKey } from "../../stores/composerSendKey";
import { draftMessageKey } from "../../stores/useAttachmentPreviewStore";
import { useUIStore } from "../../stores/useUIStore";
import type { Actor, LedgerEvent, Task } from "../../types";
import { formatSendMessageError, isSendResultUnknown } from "../../utils/chatSend";
import { newClientId } from "../../utils/clientId";
import { transferFiles } from "../../utils/clipboardFiles";
import { useTaskConversation } from "../taskView/useTaskConversation";
import {
  EMPTY_STEP_ENTRY,
  stepDraftHasContent,
  stepKey,
  type PendingReplyStoreApi,
  type StepDraft,
} from "./store";
import type { UserTaskItem } from "./usePendingSummary";
import { followUpEvents, followUpNames } from "./userTaskFollowUp";

// Messages here belong to Groups that are not selected: names come from each message's own
// snapshot, never from the selected Group's members.
const NO_ACTORS: Actor[] = [];
const NO_ACTOR_MAP = new Map<string, Actor>();
const NO_TASKS = new Map<string, Task>();
// Answers that leave open whether the daemon recorded the message, besides a lost request or
// reply: a page that is not CCCC's, a daemon that dropped the connection after the request,
// and a check of the ID that failed this time. A retry under the same ID settles it.
const UNCONFIRMED_CODES = new Set(["HTTP_ERROR", "daemon_unavailable", "idempotency_unavailable"]);
// Words alone wait this long for their answer, then go again under the same ID; files take as
// long as their upload needs.
const TEXT_SEND_TIMEOUT_MS = 10_000;

/**
 * Under a step's instructions: what was said about it since, and a box to write to the member
 * who would take the step's done notice. A message sent here is an ordinary chat message that
 * names the task; it never marks the step done.
 */
export function UserTaskReply({
  store,
  groupId,
  item,
  since,
  isDark,
  groupLabelById,
  onViewContext,
  onViewConversation,
  marking,
}: {
  store: PendingReplyStoreApi;
  groupId: string;
  item: UserTaskItem;
  /**
   * When the latest of the messages that say what to do was sent, in ms: the follow-up starts
   * after it. Null when none of them could be read, undefined while they are read.
   */
  since: number | null | undefined;
  isDark: boolean;
  groupLabelById: Record<string, string>;
  onViewContext: (eventId: string) => void;
  /** Opens the task's conversation in its Group, addressed to this member when there is one. */
  onViewConversation: (taskId: string, title: string, memberId: string) => void;
  /** Mark this step done is on its way or was confirmed: the box takes nothing new until the
   * list read again drops the row, or gives it back if the mark was refused. */
  marking: boolean;
}) {
  const { t } = useTranslation(["layout", "common", "modals"]);
  const { t: tChat } = useTranslation("chat");
  const sendKey = useComposerSendKey();
  const showError = useUIStore((state) => state.showError);
  const key = stepKey(groupId, item.taskId);
  const entry = useStore(store, (state) => state.steps[key] ?? EMPTY_STEP_ENTRY);
  // Read when the step opens, after a send and when its instructions change; the summary's
  // refresh does not read it again.
  const conversation = useTaskConversation(groupId, item.taskId, item.instructions.join(","));
  const followUp = useMemo(
    () =>
      typeof since === "number"
        ? followUpEvents(conversation.events, item.taskId, item.instructions, since)
        : [],
    [conversation.events, item.instructions, item.taskId, since],
  );
  // Your own messages in it go to members: they are named as the line above the box names them.
  const { assignee, assigneeName } = item;
  const targetId = item.replyTarget?.id;
  const targetName = item.replyTarget?.name;
  const names = useMemo(
    () =>
      followUpNames(conversation.events, [
        assignee && assigneeName ? { id: assignee, name: assigneeName } : null,
        targetId && targetName ? { id: targetId, name: targetName } : null,
      ]),
    [assignee, assigneeName, conversation.events, targetId, targetName],
  );
  const textId = useId();
  const editorRef = useRef<HTMLTextAreaElement | null>(null);
  useGrowingTextarea(editorRef, entry.draft.text, "");

  const { draft, attempt, error } = entry;
  // A send ends in the row that shows the step then, which reads the list again: a row closed
  // and opened during the send is a new one, and the one that sent no longer shows anything.
  const phase = attempt?.phase;
  const lastPhase = useRef(phase);
  const refreshConversation = conversation.refresh;
  useEffect(() => {
    const before = lastPhase.current;
    lastPhase.current = phase;
    if (before === "sending" && phase !== "sending") refreshConversation();
  }, [phase, refreshConversation]);
  const files = draft.files ?? [];
  const locked = !!attempt || marking;
  const sending = attempt?.phase === "sending";
  const target = item.replyTarget;
  // A send not yet confirmed names the member it went to, whoever the step is for now: a retry
  // goes there too.
  const shownTo = attempt ? attempt.to : target;
  const hasContent = stepDraftHasContent(draft);
  // The member named when the draft was begun is the one it was written to: another one is
  // confirmed before anything goes, and the draft stays as it is.
  const changed = !attempt && hasContent && !!target && target.id !== draft.to;
  const canSend = !!target && !changed && hasContent && !locked;

  const update = (next: Omit<StepDraft, "to">) => {
    const to = stepDraftHasContent(next) ? (hasContent ? draft.to : target?.id) : undefined;
    store.getState().setStepDraft(key, { ...next, to });
  };
  // The same limit and messages as the composer; every file is kept as its own.
  const addFiles = (picked: File[], folders: readonly string[] = []) => {
    if (locked) return;
    const { accepted, rejected } = partitionAttachments(
      picked,
      files.reduce((total, file) => total + file.size, 0),
    );
    const refused = [
      folders.length > 0 ? formatFolderAttachmentsError([...folders]) : "",
      rejected.length > 0 ? formatAttachmentsTooLargeError(rejected) : "",
    ].filter(Boolean);
    if (refused.length > 0) showError(refused.join(" "));
    if (accepted.length > 0) update({ text: draft.text, files: [...files, ...accepted] });
  };

  const send = async () => {
    const current = store.getState().steps[key] ?? EMPTY_STEP_ENTRY;
    // A send not confirmed goes again exactly as it was, to the member it was for.
    const retry = current.attempt?.phase === "uncertain";
    if (!retry && !canSend) return;
    const recipient = current.attempt?.to ?? target;
    if (!recipient) return;
    const started = store.getState().beginStep(key, recipient, newClientId);
    if (!started) return;
    const response = await sendMessage(
      groupId,
      started.text,
      [started.to.id],
      started.files.length > 0 ? [...started.files] : undefined,
      "send",
      started.clientId,
      [{ kind: "task_ref", task_id: item.taskId }],
      started.files.length > 0 ? undefined : AbortSignal.timeout(TEXT_SEND_TIMEOUT_MS),
    ).catch(() => null);
    // The authenticated scope can disappear while the request is in flight.
    if (store.getState().steps[key]?.attempt?.clientId !== started.clientId) return;
    const event = response?.ok
      ? (response.result as { event?: LedgerEvent } | undefined)?.event
      : undefined;
    const data = event?.data as { client_id?: unknown } | undefined;
    if (event?.id && data?.client_id === started.clientId) {
      store.getState().completeStep(key, started.clientId);
      return;
    }
    const code = response && !response.ok ? String(response.error?.code || "") : "";
    // No answer, or one that is not CCCC's own, says nothing about the message: it is sent
    // again under the same ID, which the daemon recognizes.
    const uncertain =
      !response || response.ok || isSendResultUnknown(code) || UNCONFIRMED_CODES.has(code);
    store
      .getState()
      .failStep(
        key,
        started.clientId,
        uncertain
          ? tChat("sendResultUnknown")
          : formatSendMessageError({ code, message: response?.error?.message, t: tChat }),
        uncertain,
      );
  };

  const sendLabel = tChat(sending ? "pendingReply.sending" : "send");
  const action =
    attempt?.phase === "uncertain" ? (
      <Button type="button" onClick={() => void send()} data-user-task-retry={item.taskId}>
        {t("common:retry")}
      </Button>
    ) : (
      // The question card's send key: beside a narrow box it keeps only its mark (lcd.css).
      <Button
        type="button"
        disabled={!canSend}
        onClick={() => void send()}
        data-ask-send
        data-user-task-send={item.taskId}
        aria-label={sendLabel}
        title={sendLabel}
      >
        <span data-ask-send-mark aria-hidden="true">
          {sending ? (
            <LcdSpinner className="h-4 w-4">
              <SendIcon size={16} strokeWidth={1.25} />
            </LcdSpinner>
          ) : (
            <SendIcon size={16} strokeWidth={1.25} />
          )}
        </span>
        <span data-ask-send-label>{sendLabel}</span>
      </Button>
    );

  return (
    <>
      <div
        className="flex flex-col gap-3 border-t border-[var(--glass-border-subtle)] pt-3"
        data-user-task-follow-up={item.taskId}
      >
        <div className="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-[var(--color-text-secondary)]">
          <span className="font-medium text-[var(--color-text-primary)]">
            {t("userTaskFollowUp")}
          </span>
          <IconButton
            type="button"
            variant="ghost"
            size="touch"
            className="pointer-fine:h-8 pointer-fine:w-8"
            label={t("userTaskFollowUpRefresh")}
            disabled={conversation.loading}
            onClick={conversation.refresh}
            data-user-task-follow-up-refresh={item.taskId}
          >
            <RefreshIcon size={14} />
          </IconButton>
          <span role="status">
            {/* Without one instruction read, nothing says where the follow-up begins. */}
            {conversation.error || since === null
              ? t("userTaskFollowUpUnavailable")
              : (conversation.loading && !conversation.loaded) || since === undefined
                ? t("common:loading")
                : conversation.loaded && followUp.length === 0
                  ? t("userTaskFollowUpNone")
                  : null}
          </span>
          <button
            type="button"
            className="ml-auto min-h-9 min-w-0 break-words text-left underline sm:ml-2"
            onClick={() => onViewConversation(item.taskId, item.title, target?.id ?? "")}
            data-user-task-view-conversation={item.taskId}
          >
            {t("modals:context.viewTaskConversation")}
          </button>
        </div>
        {followUp.map((event) => (
          <div key={event.id} data-message-row="" data-user-task-follow-up-message={event.id}>
            <MessageBubble
              event={event}
              actorById={NO_ACTOR_MAP}
              actors={NO_ACTORS}
              displayNameMap={names}
              agentState={null}
              taskById={NO_TASKS}
              isDark={isDark}
              groupId={groupId}
              groupLabelById={groupLabelById}
              onViewContext={onViewContext}
            />
          </div>
        ))}
      </div>
      <div className="flex flex-col gap-2" data-user-task-reply={item.taskId}>
        {/* The box's name is who it writes to; without anyone, why nothing can be sent. */}
        <label
          htmlFor={textId}
          className="min-w-0 break-words text-xs text-[var(--color-text-secondary)]"
          title={shownTo && shownTo.name !== shownTo.id ? shownTo.id : undefined}
          data-user-task-reply-to={shownTo?.id ?? ""}
        >
          {shownTo ? t("userTaskReplyTo", { name: shownTo.name }) : t("userTaskReplyNoTarget")}
        </label>
        {changed && target ? (
          <div
            role="status"
            className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-[var(--color-text-primary)]"
            data-user-task-reply-changed={target.id}
          >
            <span className="min-w-0 break-words">
              {t("userTaskReplyTargetChanged", { name: target.name })}
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => store.getState().setStepDraft(key, { ...draft, to: target.id })}
              data-user-task-reply-confirm={target.id}
            >
              {t("common:confirm")}
            </Button>
          </div>
        ) : null}
        {files.length > 0 ? (
          <ComposerFileTray
            groupId={groupId}
            draftKey={draftMessageKey(textId)}
            files={files}
            onRemove={
              locked
                ? undefined
                : (index) =>
                    update({ text: draft.text, files: files.filter((_, at) => at !== index) })
            }
            removeLabel={(file) => tChat("removeAttachment", { name: file.name })}
          />
        ) : null}
        <div className="lcd-ask-answer !mt-0">
          <Textarea
            ref={editorRef}
            id={textId}
            rows={2}
            className="max-h-[min(12rem,40dvh)] resize-none"
            value={draft.text}
            // Read-only, not disabled, while a send is out: the box keeps the keyboard's focus,
            // and its words can still be selected.
            readOnly={locked}
            aria-readonly={locked || undefined}
            placeholder={tChat("messagePlaceholder")}
            onChange={(event) => update({ text: event.target.value, files: draft.files })}
            onPaste={(event) => {
              // Files attach, and a folder is named; text alone stays with the box.
              const { files: pasted, folders } = transferFiles(event.clipboardData);
              if (pasted.length === 0 && folders.length === 0) return;
              event.preventDefault();
              addFiles(pasted, folders);
            }}
            onKeyDown={(event) => {
              // The composer's send key. An input method's Enter stays with it, and no key
              // marks the step done.
              const native = event.nativeEvent as KeyboardEvent & { keyCode?: number };
              if (native.isComposing || native.keyCode === 229) return;
              if (!isComposerSendKeystroke(sendKey, event)) return;
              event.preventDefault();
              void send();
            }}
          />
          {/* While a send is unconfirmed, the retry is the only key, as on a question. */}
          {attempt?.phase === "uncertain" ? null : (
            <AttachFilesButton disabled={locked} onFiles={(picked) => addFiles(picked)} />
          )}
          {action}
        </div>
        {error ? (
          <p className="whitespace-pre-wrap text-sm text-[var(--destructive)]" role="alert">
            {error}
          </p>
        ) : null}
      </div>
    </>
  );
}
