import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { codexVoiceErrorText } from "../../features/codexVoice/codexVoiceControllerText";
import type { VoiceConversationTurn } from "../../features/codexVoice/codexVoiceProtocol";
import {
  RELAY_RESULT_UNKNOWN,
  TURN_SPANS_SWITCH,
  type VoiceCallLogEntry,
  type VoiceMessageRef,
} from "../../features/codexVoice/voiceCallLog";
import { compactGroupTitle, voiceTargetLabel } from "../../features/codexVoice/voiceTargetText";
import { classNames } from "../../utils/classNames";
import { ChevronDownIcon, ChevronRightIcon } from "../Icons";

type LogLine = {
  key: string;
  /** What the row shows: long Group titles clipped so names stay in view. */
  text: string;
  /** The whole line, for the tooltip. */
  full: string;
  message?: VoiceMessageRef;
  openChet?: boolean;
  warn: boolean;
  /** What a failed or unconfirmed request asked, so the user can tell which one it was. */
  asked?: string;
};

/**
 * `t` reads this view's own words; `errorT` reads the host's reason codes, which live with the
 * other voice errors. Each line is built twice, compact and whole.
 */
function lines(t: TFunction, errorT: TFunction, log: readonly VoiceCallLogEntry[]): LogLine[] {
  const both = (build: (compact: boolean) => string) => ({ text: build(true), full: build(false) });
  return log.flatMap((entry, index): LogLine[] => {
    switch (entry.kind) {
      case "outcome": {
        const recipients = entry.recipients.map((recipient, position) => {
          const { asked } = recipient;
          // Namesakes in two Groups read apart on the same line.
          const nameOf = (compact: boolean) =>
            recipient.groupTitle
              ? t("chat:voiceTarget.member", {
                  group: compact ? compactGroupTitle(recipient.groupTitle) : recipient.groupTitle,
                  name: recipient.name,
                })
              : recipient.name;
          const words = both((compact) => {
            const name = nameOf(compact);
            if (recipient.state === "recorded")
              return t(asked ? "chat:voiceRelay.recorded" : "chat:voiceRelay.recordedName", {
                name,
                asked,
              });
            if (recipient.state === "accepted")
              return t(asked ? "chat:voiceRelay.accepted" : "chat:voiceRelay.acceptedName", {
                name,
                asked,
              });
            if (recipient.state === "rejected") {
              // A sentence refused for crossing a switch says so even when only the result does.
              const reason =
                recipient.reason || (entry.reason === TURN_SPANS_SWITCH ? entry.reason : "");
              return reason
                ? t("chat:voiceRelay.rejectedReason", {
                    name,
                    reason: codexVoiceErrorText(errorT, reason),
                  })
                : t("chat:voiceRelay.rejected", { name });
            }
            return t("chat:voiceRelay.unconfirmed", { name });
          });
          const warn = recipient.state === "rejected" || recipient.state === "unconfirmed";
          // Landed lines quote the request; a failed or unconfirmed one quotes it under its reason.
          const quoted = warn && asked ? asked : undefined;
          return {
            key: `${index}-${position}`,
            ...words,
            message: recipient.message,
            warn,
            asked: quoted,
          };
        });
        // A reason beside results (an unknown result, say) is the results' to tell. Alone, it
        // says the request was not sent, and why, unless the host could not tell whether it was:
        // then the result is unknown, to check before saying it again.
        if (entry.reason && recipients.length === 0) {
          const reason = codexVoiceErrorText(errorT, entry.reason);
          const text = t(
            entry.reason === RELAY_RESULT_UNKNOWN
              ? "chat:voiceRelay.unknownReason"
              : "chat:voiceRelay.notSentReason",
            { reason },
          );
          return [{ key: `${index}-reason`, text, full: text, warn: true }];
        }
        return recipients;
      }
      case "reply":
        return [
          {
            key: `${index}`,
            ...both((compact) => {
              const name = voiceTargetLabel(t, entry.source, compact);
              return entry.topic
                ? t("chat:voiceRelay.replied", { name, topic: entry.topic })
                : t("chat:voiceRelay.repliedName", { name });
            }),
            message: entry.message,
            warn: false,
          },
        ];
      case "chet_terminal": {
        const status = t(`chat:voiceRelay.chetTerminal.${entry.status}`);
        const text = entry.topic
          ? t("chat:voiceRelay.chetTerminalTopic", { status, topic: entry.topic })
          : status;
        return [
          {
            key: `${index}`,
            text,
            full: text,
            openChet: true,
            warn: entry.status === "failed" || entry.status === "not_started",
          },
        ];
      }
      case "switched":
        return [
          {
            key: `${index}`,
            ...both((compact) =>
              t("chat:voiceTarget.switched", {
                target: voiceTargetLabel(t, entry.target, compact),
              }),
            ),
            warn: false,
          },
        ];
      case "switch_failed":
        return [
          {
            key: `${index}`,
            ...both((compact) =>
              t("chat:voiceTarget.switchFailed", {
                target: voiceTargetLabel(t, entry.target, compact),
                reason: codexVoiceErrorText(errorT, entry.reason),
              }),
            ),
            warn: true,
          },
        ];
      case "switch_notice": {
        const text = t("chat:voiceTarget.spanNotice");
        return [{ key: `${index}`, text, full: text, warn: true }];
      }
    }
  });
}

/**
 * What this page's call did: who was handed what, who replied about what, and switches of the
 * agent it talks to. A line with a message opens it in that message's own Group. The call's
 * transcript, kept only in this page, folds out beneath to compare with what was sent.
 */
export function CodexVoiceCallLog({
  log,
  limit,
  transcript = [],
  onOpenMessage,
  onOpenChet,
}: {
  log: readonly VoiceCallLogEntry[];
  /** How many of the latest lines to show. */
  limit: number;
  transcript?: readonly VoiceConversationTurn[];
  onOpenMessage?: (groupId: string, eventId: string) => void;
  onOpenChet?: () => void;
}) {
  const { t } = useTranslation(["chat", "modals"]);
  const { t: errorT } = useTranslation("modals");
  const [transcriptOpen, setTranscriptOpen] = useState(false);
  const shown = lines(t, errorT, log).slice(-limit);
  // One plain note for the transcript as a whole. A line spoken with a member never goes to
  // Chet's history, so "not saved" is ordinary use, not a failure; only Chet's own lines are kept.
  const transcriptNote = transcript.some((turn) => turn.save === "unconfirmed")
    ? t("chat:voiceCall.transcriptUnconfirmed")
    : transcript.some((turn) => turn.save === "not_saved")
      ? t("chat:voiceCall.transcriptLocal")
      : "";
  if (shown.length === 0 && transcript.length === 0) return null;
  return (
    <div className="min-w-0" data-voice-call-log>
      {shown.map((line) => {
        const className = classNames(
          "mt-0.5 block w-full text-left text-xs",
          // Why a request was not sent is read in full: a phone has no hover title.
          line.warn
            ? "whitespace-normal break-words text-amber-700 dark:text-amber-300"
            : "truncate text-[var(--color-text-secondary)]",
        );
        const asked = line.asked ? t("chat:voiceRelay.askedQuote", { asked: line.asked }) : "";
        const full = asked ? `${line.full}\n${asked}` : line.full;
        // The reason stays whole; a long request keeps two lines here and all of it in the title
        // and the transcript.
        const body = asked ? (
          <>
            {line.text}
            <span
              className="line-clamp-2 break-words text-[var(--color-text-secondary)] [overflow-wrap:anywhere]"
              data-voice-call-asked
            >
              {asked}
            </span>
          </>
        ) : (
          line.text
        );
        const message = line.message;
        const open =
          message && onOpenMessage
            ? () => onOpenMessage(message.groupId, message.eventId)
            : line.openChet
              ? onOpenChet
              : undefined;
        return open ? (
          <button
            key={line.key}
            type="button"
            className={classNames(className, "hover:underline")}
            title={`${full}\n${t(line.openChet ? "chat:voiceRelay.openChet" : "chat:voiceRelay.open")}`}
            onClick={open}
            data-voice-call-line
          >
            {body}
          </button>
        ) : (
          <span key={line.key} className={className} title={full} data-voice-call-line>
            {body}
          </span>
        );
      })}
      {transcript.length > 0 ? (
        <>
          <button
            type="button"
            className="mt-1 flex items-center gap-1 text-left text-xs text-[var(--color-text-muted)] hover:underline"
            aria-expanded={transcriptOpen}
            onClick={() => setTranscriptOpen((open) => !open)}
            data-voice-call-transcript-toggle
          >
            {transcriptOpen ? (
              <ChevronDownIcon size={12} aria-hidden="true" />
            ) : (
              <ChevronRightIcon size={12} aria-hidden="true" />
            )}
            {t("chat:voiceRelay.transcript")}
          </button>
          {transcriptOpen ? (
            <span
              className="mt-1 block max-h-48 overflow-y-auto text-xs text-[var(--color-text-secondary)]"
              data-voice-call-transcript
            >
              {transcriptNote ? (
                <span
                  className="mb-1 block text-[var(--color-text-muted)]"
                  data-voice-transcript-note
                >
                  {transcriptNote}
                </span>
              ) : null}
              {transcript.map((turn) => (
                <span key={turn.id} className="mt-0.5 block whitespace-pre-wrap break-words">
                  <span className="font-semibold">
                    {turn.role === "user"
                      ? t("chat:voiceRelay.transcriptYou")
                      : t("modals:chet.realtimeVoice")}
                  </span>
                  {"："}
                  {turn.text}
                </span>
              ))}
            </span>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
