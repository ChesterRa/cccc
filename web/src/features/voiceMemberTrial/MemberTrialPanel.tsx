import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { fetchLedgerStatuses, fetchLedgerTail, sendMessage } from "../../services/api";
import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import type { Actor, LedgerEvent, LedgerEventStatusPayload } from "../../types";
import { actorGenerationIdentity } from "../../utils/actorIdentity";
import { newClientId } from "../../utils/clientId";
import type { MemberVoiceSpeechEvent } from "../codexVoice/codexVoiceSession";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
// The terminal and this trial accept the same members: running, enabled, local, not Web Model.
import { canJoinGroupTerminal } from "../groupTerminal/groupTerminalCollaboration";
import {
  deliveryFromObligation,
  EMPTY_TRIAL,
  matchesReceipt,
  memberTrialReducer,
  receiptStatusKey,
  type TrialMember,
  type TrialReceipt,
} from "./memberTrialState";

/**
 * The application instruction for the trial's Persona call. Both voice providers receive it
 * verbatim as the whole session instruction; an empty instruction keeps the trial from starting.
 */
export const MEMBER_TRIAL_INSTRUCTIONS =
  "Listen quietly while the user dictates. The user confirms the recipient and text in CCCC, which sends the message to that member. Speak only when CCCC supplies a status update. Read the status sentence in the user's language, keeping the member name and the stated result. Then listen again.";

/** Answers that leave open whether the Group recorded the message: the record decides. */
const UNKNOWN_SEND_CODES = new Set([
  "daemon_unavailable",
  "NETWORK_ERROR",
  "EMPTY_RESPONSE",
  "PARSE_ERROR",
  "HTTP_ERROR",
]);
const READ_BACK_LINES = 60;

type Props = {
  controller: CodexVoiceSessionController;
  /** The local Group actually shown; empty while a remote Group or the request list covers it. */
  groupId: string;
  /** For tests and isolated checks only; the product uses MEMBER_TRIAL_INSTRUCTIONS. */
  instructions?: string;
};

function trialMember(actor: Actor): TrialMember | null {
  const generation = actorGenerationIdentity(actor);
  if (!actor.id || !generation || !canJoinGroupTerminal(actor)) return null;
  return { id: actor.id, title: actor.title || actor.id, generation };
}

/**
 * A send activates any Group that is not Active or not running (message_wake.rs), idle
 * included, and the trial must not wake a Group: it needs one that is active and running.
 */
function groupAcceptsTrial(
  doc: { group_id?: string; state?: string; running?: boolean } | null,
  groupId: string,
): boolean {
  if (!doc || !groupId || doc.group_id !== groupId) return false;
  return doc.state === "active" && doc.running !== false;
}

export function MemberTrialPanel({
  controller,
  groupId,
  instructions = MEMBER_TRIAL_INSTRUCTIONS,
}: Props) {
  const { t } = useTranslation("chat");
  const [state, dispatch] = useReducer(memberTrialReducer, EMPTY_TRIAL);
  const [problem, setProblem] = useState("");
  const [readFeedback, setReadFeedback] = useState("");
  const startGroupRef = useRef("");
  // One confirmation per heard turn, locked before its request key exists: a second click in
  // the same render must not create a second request.
  const lockedTurnsRef = useRef(new Set<string>());
  const statusReadRef = useRef(new Set<string>());
  const actors = useGroupStore((store) => store.actors);
  const groupDoc = useGroupStore((store) => store.groupDoc);
  const trialGroupId = state.groupId || "";
  const events = useGroupStore((store) => store.chatByGroup[trialGroupId]?.events);
  const members = useMemo(
    () => (actors || []).map(trialMember).filter((member): member is TrialMember => !!member),
    [actors],
  );
  const call = controller.call;
  const inTrial = controller.owned && call?.mode === "persona";
  const groupReady = groupAcceptsTrial(groupDoc, trialGroupId);

  // The call begins and ends with its generation; unconfirmed speech never crosses it.
  useEffect(() => {
    if (inTrial && call?.generation && startGroupRef.current) {
      dispatch({ type: "begin", generation: call.generation, groupId: startGroupRef.current });
    } else if (!inTrial) {
      dispatch({ type: "end" });
    }
  }, [inTrial, call?.generation]);

  // Also after each begin: the user may have left the Group while the call was connecting.
  useEffect(() => {
    dispatch({ type: "visible", groupId: groupId || null });
  }, [groupId, state.generation]);

  // A selected member that stopped or was replaced is no longer a target.
  useEffect(() => {
    const target = state.target;
    if (!target) return;
    const current = members.find((member) => member.id === target.id);
    if (!current || current.generation !== target.generation) {
      dispatch({ type: "target", member: null });
    }
  }, [members, state.target]);

  // Receipts follow the Group's records: the message by its request key, then its delivery
  // and the recipient's reply. No timers: the open Group stream brings each change.
  useEffect(() => {
    if (!events) return;
    for (const receipt of state.receipts) {
      if (receipt.groupId !== trialGroupId) continue;
      if (!receipt.eventId) {
        const recorded = events.find((event) => matchesReceipt(event, receipt));
        if (recorded?.id)
          dispatch({ type: "recorded", clientId: receipt.clientId, eventId: recorded.id });
        continue;
      }
      const message = events.find((event) => event.id === receipt.eventId);
      const obligations = (message as { _obligation_status?: Record<string, unknown> } | undefined)
        ?._obligation_status;
      const entry = obligations?.[receipt.recipient.id] as
        | { delivery_state?: unknown; delivery_evidence?: unknown; replied?: unknown }
        | undefined;
      if (entry) {
        dispatch({
          type: "delivery",
          eventId: receipt.eventId,
          recipientId: receipt.recipient.id,
          delivery: deliveryFromObligation(entry),
        });
      }
      const replied =
        entry?.replied === true ||
        events.some((event) => {
          const data = (event.data || {}) as { reply_to?: unknown };
          return (
            event.kind === "chat.message" &&
            event.by === receipt.recipient.id &&
            data.reply_to === receipt.eventId
          );
        });
      if (replied)
        dispatch({ type: "replied", eventId: receipt.eventId, recipientId: receipt.recipient.id });
    }
  }, [events, state.receipts, trialGroupId]);

  // A recorded message's delivery may predate this page's stream: read its status once.
  useEffect(() => {
    for (const receipt of state.receipts) {
      const { eventId, groupId: receiptGroup, recipient } = receipt;
      if (!eventId || statusReadRef.current.has(eventId)) continue;
      statusReadRef.current.add(eventId);
      void fetchLedgerStatuses(receiptGroup, [eventId]).then((response) => {
        if (!response.ok) return;
        const statuses = response.result.statuses as Record<string, LedgerEventStatusPayload>;
        const entry = statuses[eventId]?.obligation_status?.[recipient.id] as
          | { delivery_state?: unknown; delivery_evidence?: unknown; replied?: unknown }
          | undefined;
        if (!entry) return;
        dispatch({
          type: "delivery",
          eventId,
          recipientId: recipient.id,
          delivery: deliveryFromObligation(entry),
        });
        if (entry.replied === true)
          dispatch({ type: "replied", eventId, recipientId: recipient.id });
      });
    }
  }, [state.receipts]);

  // The page-level checks hide the panel; a click already on its way is checked again here.
  const stillAllowed = useCallback(
    () => useUIStore.getState().isWebAdmin === true && !!controller.call?.connected,
    [controller.call?.connected],
  );

  const onSpeech = useCallback((event: MemberVoiceSpeechEvent) => {
    dispatch({ type: "speech", event });
  }, []);

  const instructionsReady = instructions.trim().length > 0;
  const start = useCallback(() => {
    if (!groupId || controller.isEngaged || !instructionsReady) return;
    startGroupRef.current = groupId;
    setProblem("");
    void controller.startMemberTrial({
      applicationContext: { id: "member-voice-trial", instructions, mode: "persona" },
      onSpeech,
    });
  }, [controller, groupId, instructions, instructionsReady, onSpeech]);

  // A lost answer is settled from a bounded read of the Group's recent messages.
  const readBack = useCallback(async (receipt: TrialReceipt) => {
    const response = await fetchLedgerTail(receipt.groupId, READ_BACK_LINES);
    if (!response.ok) return;
    const recorded = response.result.events.find((event) => matchesReceipt(event, receipt));
    if (recorded?.id)
      dispatch({ type: "recorded", clientId: receipt.clientId, eventId: recorded.id });
  }, []);

  const confirm = useCallback(async () => {
    const draft = state.draft;
    if (!draft?.recipient || !state.groupId || state.away || !inTrial || !state.generation) return;
    if (groupId !== state.groupId) return;
    if (!stillAllowed()) {
      setProblem(t("memberVoiceTrial.notAllowed"));
      return;
    }
    if (!groupReady) {
      setProblem(t("memberVoiceTrial.groupInactive"));
      return;
    }
    // The roster may have changed since the segment began: same member, same registration.
    const current = members.find((member) => member.id === draft.recipient!.id);
    if (!current || current.generation !== draft.recipient.generation) {
      setProblem(t("memberVoiceTrial.memberChanged", { name: draft.recipient.title }));
      return;
    }
    const turnKey = `${state.generation}:${draft.turnId}`;
    if (lockedTurnsRef.current.has(turnKey)) return;
    lockedTurnsRef.current.add(turnKey);
    setProblem("");
    const clientId = newClientId();
    const receipt: TrialReceipt = {
      clientId,
      groupId: state.groupId,
      recipient: draft.recipient,
      text: draft.text,
      submit: "submitting",
      eventId: null,
      delivery: "none",
      replied: false,
    };
    dispatch({ type: "confirm", clientId });
    const response = await sendMessage(
      state.groupId,
      draft.text,
      [draft.recipient.id],
      undefined,
      "send",
      clientId,
    );
    if (response.ok) {
      const event = (response.result as { event?: LedgerEvent } | undefined)?.event;
      if (event?.id && matchesReceipt(event, receipt)) {
        dispatch({ type: "sent", clientId, eventId: event.id });
        return;
      }
      // An answer that does not describe exactly this message leaves the record to decide.
      dispatch({ type: "send_failed", clientId, unknown: true });
      void readBack(receipt);
      return;
    }
    const unknown = UNKNOWN_SEND_CODES.has(response.error.code);
    dispatch({ type: "send_failed", clientId, unknown });
    if (unknown) void readBack(receipt);
  }, [
    groupId,
    groupReady,
    inTrial,
    members,
    readBack,
    state.away,
    state.draft,
    state.generation,
    state.groupId,
    stillAllowed,
    t,
  ]);

  const statusText = useCallback(
    (receipt: TrialReceipt) =>
      receipt.submit === "submitting"
        ? t("memberVoiceTrial.status.submitting", { name: receipt.recipient.title })
        : t(`memberVoiceTrial.status.${receiptStatusKey(receipt)}`, {
            name: receipt.recipient.title,
          }),
    [t],
  );

  const readStatus = useCallback(() => {
    const latest = state.receipts[0];
    if (!latest) return;
    if (!stillAllowed()) {
      setReadFeedback(t("memberVoiceTrial.readStatusUnavailable"));
      return;
    }
    // The session adds the status-update heading for the provider.
    const accepted = controller.readMemberTrialStatus(statusText(latest));
    setReadFeedback(accepted ? "" : t("memberVoiceTrial.readStatusUnavailable"));
  }, [controller, state.receipts, statusText, stillAllowed, t]);

  const draft = state.draft;
  const latestNote = state.notes[0];
  return (
    <section
      className="fixed bottom-4 right-4 z-40 flex max-h-[70vh] w-[22rem] max-w-[calc(100vw-2rem)] flex-col gap-3 overflow-y-auto rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-elevated)] p-3 text-sm shadow-lg"
      aria-label={t("memberVoiceTrial.title")}
      data-member-voice-trial
    >
      <header className="flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold">{t("memberVoiceTrial.title")}</h2>
        {inTrial ? (
          <button
            type="button"
            className="rounded-md px-2 py-1 text-xs hover:bg-[var(--glass-tab-bg)]"
            onClick={() => void controller.disconnect()}
          >
            {t("memberVoiceTrial.stop")}
          </button>
        ) : null}
      </header>
      {!inTrial ? (
        <div className="flex flex-col gap-2">
          <p className="text-xs text-[var(--color-text-secondary)]">
            {t("memberVoiceTrial.intro")}
          </p>
          <button
            type="button"
            className="rounded-md border border-[var(--glass-border-subtle)] px-3 py-1.5 hover:bg-[var(--glass-tab-bg)] disabled:opacity-40"
            disabled={!groupId || controller.isEngaged || !instructionsReady}
            onClick={start}
            data-member-voice-trial-start
          >
            {t("memberVoiceTrial.start")}
          </button>
          {!instructionsReady ? (
            <p className="text-xs text-[var(--color-text-tertiary)]">
              {t("memberVoiceTrial.pendingInstructions")}
            </p>
          ) : null}
          {controller.error ? (
            <p className="text-xs text-red-600 dark:text-red-300">{controller.error}</p>
          ) : null}
        </div>
      ) : (
        <>
          {state.away ? (
            <p className="text-xs text-amber-700 dark:text-amber-300">
              {t("memberVoiceTrial.away")}
            </p>
          ) : null}
          {!state.away && !groupReady ? (
            <p className="text-xs text-amber-700 dark:text-amber-300">
              {t("memberVoiceTrial.groupInactive")}
            </p>
          ) : null}
          <div className="flex flex-col gap-1.5">
            <div className="text-xs text-[var(--color-text-secondary)]">
              {t("memberVoiceTrial.targets")}
            </div>
            {members.length === 0 ? (
              <p className="text-xs text-[var(--color-text-tertiary)]">
                {t("memberVoiceTrial.noMembers")}
              </p>
            ) : (
              <div className="flex flex-wrap gap-1.5" role="group">
                {members.map((member) => (
                  <button
                    key={member.id}
                    type="button"
                    aria-pressed={state.target?.id === member.id}
                    disabled={!groupReady}
                    className="rounded-full border border-[var(--glass-border-subtle)] px-2.5 py-1 text-xs aria-pressed:bg-[var(--glass-tab-bg-active)] aria-pressed:font-medium disabled:opacity-40"
                    onClick={() => dispatch({ type: "target", member })}
                    data-member-voice-target={member.id}
                  >
                    {member.title}
                  </button>
                ))}
              </div>
            )}
          </div>
          {draft ? (
            <div
              className="flex flex-col gap-2 rounded-lg border border-[var(--glass-border-subtle)] p-2"
              data-member-voice-draft
            >
              {draft.recipient ? (
                <div className="text-xs font-medium">
                  {t("memberVoiceTrial.draftTo", { name: draft.recipient.title })}
                </div>
              ) : (
                <div className="flex flex-col gap-1.5">
                  <div className="text-xs">
                    {t(`memberVoiceTrial.choose.${draft.choose ?? "unseen"}`)}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {members.map((member) => (
                      <button
                        key={member.id}
                        type="button"
                        className="rounded-full border border-[var(--glass-border-subtle)] px-2.5 py-1 text-xs hover:bg-[var(--glass-tab-bg)]"
                        onClick={() => dispatch({ type: "choose", member })}
                        data-member-voice-choose={member.id}
                      >
                        {member.title}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              <p className="whitespace-pre-wrap break-words text-sm">{draft.text}</p>
              <div className="flex gap-2">
                <button
                  type="button"
                  className="rounded-md bg-[var(--color-accent-primary)] px-3 py-1 text-xs text-white disabled:opacity-40"
                  disabled={!draft.recipient || state.away || !groupReady}
                  onClick={() => void confirm()}
                  data-member-voice-send
                >
                  {t("memberVoiceTrial.send")}
                </button>
                <button
                  type="button"
                  className="rounded-md px-3 py-1 text-xs hover:bg-[var(--glass-tab-bg)]"
                  onClick={() => dispatch({ type: "cancel" })}
                >
                  {t("memberVoiceTrial.cancel")}
                </button>
              </div>
            </div>
          ) : null}
          {problem ? <p className="text-xs text-amber-700 dark:text-amber-300">{problem}</p> : null}
          {latestNote ? (
            <div className="flex flex-col gap-1" data-member-voice-note>
              <p className="text-xs text-[var(--color-text-tertiary)]">
                {t(`memberVoiceTrial.note.${latestNote.reason}`)}
              </p>
              {latestNote.text ? (
                <p
                  className="select-text whitespace-pre-wrap break-words rounded-md border border-[var(--glass-border-subtle)] px-2 py-1.5 text-sm"
                  data-member-voice-note-text
                >
                  {latestNote.text}
                </p>
              ) : null}
            </div>
          ) : null}
          {state.receipts.length > 0 ? (
            <div className="flex flex-col gap-1.5">
              <div className="flex items-center justify-between">
                <div className="text-xs text-[var(--color-text-secondary)]">
                  {t("memberVoiceTrial.receipts")}
                </div>
                <button
                  type="button"
                  className="rounded-md px-2 py-0.5 text-xs hover:bg-[var(--glass-tab-bg)]"
                  onClick={readStatus}
                  data-member-voice-read-status
                >
                  {t("memberVoiceTrial.readStatus")}
                </button>
              </div>
              {readFeedback ? (
                <p className="text-xs text-[var(--color-text-tertiary)]">{readFeedback}</p>
              ) : null}
              <ol className="flex flex-col gap-1.5">
                {state.receipts.map((receipt) => (
                  <li
                    key={receipt.clientId}
                    className="flex flex-col gap-0.5 text-xs"
                    data-member-voice-receipt={receipt.clientId}
                  >
                    <span className="font-medium">{statusText(receipt)}</span>
                    <span className="line-clamp-2 text-[var(--color-text-tertiary)]">
                      {receipt.text}
                    </span>
                  </li>
                ))}
              </ol>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}
