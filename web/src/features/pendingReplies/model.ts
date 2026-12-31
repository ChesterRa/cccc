import type { ChatMessageData, LedgerEvent, LedgerEventStatusPayload } from "../../types";
import type { PendingReplyAnswer } from "../../services/api/pendingReplies";
import { isChetAnswer } from "../../utils/chetIdentity";
import { projectMessageMode } from "../../utils/crossGroupRecipients";
import { isConnectMessage } from "../../utils/crossInstanceMessages";
import { mergeObligationStatus, mergeUserRequestStatus } from "../../utils/mergeLedgerEvents";
import type { ReplyOption, ReplyState, StructuredQuestion } from "./types";

type ReplyView = { state: ReplyState; question: StructuredQuestion | null; cancelReason?: string };

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/** Do not interpret an unfamiliar or malformed descriptor as a choice. */
export function parseQuestion(value: unknown): StructuredQuestion | null {
  const input = record(value);
  if (
    !input ||
    input.v !== 1 ||
    typeof input.prompt !== "string" ||
    (input.context !== undefined && typeof input.context !== "string") ||
    (input.options !== undefined && !Array.isArray(input.options))
  )
    return null;
  // The canonical v1 serializer omits the empty options array for a text-only question.
  const values: unknown[] = input.options === undefined ? [] : (input.options as unknown[]);
  if (![0, 2, 3, 4].includes(values.length)) return null;
  const options = [];
  for (const [index, value] of values.entries()) {
    const option = record(value);
    if (
      !option ||
      option.id !== String.fromCharCode(65 + index) ||
      typeof option.label !== "string" ||
      (option.consequence !== undefined && typeof option.consequence !== "string")
    )
      return null;
    options.push({
      id: option.id,
      label: option.label,
      ...(typeof option.consequence === "string" ? { consequence: option.consequence } : {}),
    });
  }
  let recommended: StructuredQuestion["recommended"];
  if (input.recommended !== undefined && input.recommended !== null) {
    const value = record(input.recommended);
    if (
      !value ||
      typeof value.option_id !== "string" ||
      !options.some((option) => option.id === value.option_id) ||
      typeof value.reason !== "string"
    )
      return null;
    recommended = { option_id: value.option_id, reason: value.reason };
  }
  return {
    v: 1,
    prompt: input.prompt,
    ...(typeof input.context === "string" ? { context: input.context } : {}),
    options,
    ...(recommended ? { recommended } : {}),
  };
}

/** The context and the question to show, the question once. A sender often repeats the
 *  question as the message text, which becomes the context, or ends the context with it. */
export function questionDisplayParts(question: StructuredQuestion): string[] {
  const prompt = question.prompt.trim();
  const context = (question.context ?? "").trim();
  if (!context || context === prompt) return [question.prompt];
  // Cut the repeated last paragraph off the context as written, so blank lines earlier
  // in it, as in a code block, stay as they were.
  const last = [...context.matchAll(/\n\s*\n/g)].pop();
  if (last?.index !== undefined && context.slice(last.index + last[0].length).trim() === prompt)
    return [context.slice(0, last.index).trimEnd(), question.prompt];
  return [question.context ?? "", question.prompt];
}

const isAscii = (char: string) => (char.codePointAt(0) ?? 0) <= 0x7f;
// Unicode White_Space, as Rust's `trim_start` and `char::is_whitespace` use; `trimStart` and
// `\s` follow ECMAScript's set (with U+FEFF, without U+0085).
const trimSpaceStart = (value: string) => value.replace(/^\p{White_Space}+/u, "");

/**
 * The label for a place that prints the option's id in front of it; the same rule as
 * `QuestionOption::display_label` in cccc-contracts. Requesters often letter options
 * themselves ("A. Ship now", "A：现在做", "A 现在做"), which would show the id twice.
 * Only the option's own id is dropped, and only before a separator or before a space and
 * a non-ASCII character; after an ASCII separator a space or a non-ASCII character must
 * follow, so "A.M. slot" stays whole. A dash (— or –) is a separator only with a space on
 * each side, so "A—B testing" stays whole. Another option's letter ("A 之外…") is a reference
 * and stays, and so does a label that would be left empty. Stored text, answer matching
 * and places that print the label alone keep it as written.
 */
export function optionDisplayLabel(id: string, label: string): string {
  const start = trimSpaceStart(label);
  if (!start.startsWith(id)) return label;
  const rest = start.slice(id.length);
  const spaced = trimSpaceStart(rest);
  const [first, second] = Array.from(spaced);
  let shown: string;
  if (
    [".", ":", ")"].includes(first) &&
    second !== undefined &&
    (/\p{White_Space}/u.test(second) || !isAscii(second))
  )
    shown = spaced.slice(1);
  else if (["．", "、", "：", "）"].includes(first)) shown = spaced.slice(1);
  else if (
    ["—", "–"].includes(first) &&
    spaced.length < rest.length &&
    second !== undefined &&
    /\p{White_Space}/u.test(second)
  )
    shown = spaced.slice(1);
  else if (["—", "–"].includes(first)) return label;
  else if (first !== undefined && spaced.length < rest.length && !isAscii(first)) shown = spaced;
  else return label;
  shown = trimSpaceStart(shown);
  return shown || label;
}

/** The question as a record, without the instruction to answer it. */
export function recordedQuestionText(
  question: StructuredQuestion,
  recommendedLabel: string,
): string {
  return [...questionDisplayParts(question), recordedQuestionOptions(question, recommendedLabel)]
    .filter(Boolean)
    .join("\n\n");
}

export function recordedQuestionOptions(
  question: StructuredQuestion,
  recommendedLabel: string,
): string {
  const lines = question.options.map(
    (option) =>
      `${option.id}. ${optionDisplayLabel(option.id, option.label)}${option.consequence ? ` — ${option.consequence}` : ""}`,
  );
  if (question.recommended)
    lines.push(
      `${recommendedLabel}: ${question.recommended.option_id} — ${question.recommended.reason}`,
    );
  return lines.join("\n");
}

/** Use only a loaded, matching structured reply, never a draft, as an answer. */
export function recordedOption(
  question: StructuredQuestion | null,
  requestId: string,
  requester: string,
  reply: LedgerEvent | undefined,
): ReplyOption | null {
  if (!question || reply?.kind !== "chat.message" || (reply.by !== "user" && !isChetAnswer(reply)))
    return null;
  const data = record(reply.data);
  const answer = record(data?.answer);
  if (
    data?.reply_to !== requestId ||
    data.message_mode !== "send" ||
    !Array.isArray(data.to) ||
    data.to.length !== 1 ||
    data.to[0] !== requester ||
    typeof answer?.option_id !== "string" ||
    !(
      (answer.v === 1 &&
        answer.text == null &&
        Object.keys(answer).every((key) => ["v", "option_id", "text"].includes(key))) ||
      (answer.v === 2 &&
        typeof answer.note === "string" &&
        Object.keys(answer).every((key) => ["v", "option_id", "note"].includes(key)))
    )
  )
    return null;
  const option = question.options.find((item) => item.id === answer.option_id);
  if (!option || data.text !== choiceReceipt(option, answer.v === 2 ? String(answer.note) : null))
    return null;
  return option;
}

/** The text the daemon writes for a choice, with the user's note after a blank line. */
export function choiceReceipt(option: ReplyOption, note: string | null) {
  const choice = `Selected ${option.id}: ${option.label}`;
  return note === null ? choice : `${choice}\n\nNote: ${note}`;
}

/**
 * The contract writes answer receipts with English prefixes ("Selected A: …", "Other: …",
 * "Note: …"). Show them in the reader's language only when the stored answer and the text
 * agree exactly; otherwise null, and the text is shown as written. Ledger, copy and search
 * keep it.
 */
export function localizedAnswerReceipt(
  data: unknown,
  text: string,
  labels: { selected: (optionId: string) => string; other: string; note: string },
): string | null {
  const answer = record(record(data)?.answer);
  if (
    answer?.v === 2 &&
    typeof answer.option_id === "string" &&
    answer.option_id &&
    typeof answer.note === "string" &&
    Object.keys(answer).every((key) => ["v", "option_id", "note"].includes(key))
  ) {
    const prefix = `Selected ${answer.option_id}: `;
    const suffix = `\n\nNote: ${answer.note}`;
    const label = text.slice(prefix.length, text.length - suffix.length);
    return text.startsWith(prefix) && text.endsWith(suffix) && label && !label.includes("\n")
      ? `${labels.selected(answer.option_id)}${optionDisplayLabel(answer.option_id, label)}\n\n${labels.note}${answer.note}`
      : null;
  }
  if (
    answer?.v !== 1 ||
    Object.keys(answer).some((key) => !["v", "option_id", "text"].includes(key))
  )
    return null;
  if (typeof answer.option_id === "string" && answer.option_id && answer.text == null) {
    const prefix = `Selected ${answer.option_id}: `;
    return text.startsWith(prefix) && text.length > prefix.length
      ? `${labels.selected(answer.option_id)}${optionDisplayLabel(answer.option_id, text.slice(prefix.length))}`
      : null;
  }
  if (typeof answer.text === "string" && answer.option_id == null) {
    return text === `Other: ${answer.text}` ? `${labels.other}${answer.text}` : null;
  }
  return null;
}

/** A successful response must contain the answer that was actually sent. */
/**
 * Whether `reply` carries the files sent with the answer, in order. Compared by count and
 * size: the stored title is the name the upload kept, which a browser may have escaped.
 */
export function matchesSubmittedFiles(files: readonly File[], reply: LedgerEvent): boolean {
  const stored = record(reply.data)?.attachments;
  if (files.length === 0) return stored == null || (Array.isArray(stored) && stored.length === 0);
  return (
    Array.isArray(stored) &&
    stored.length === files.length &&
    stored.every((item, index) => record(item)?.bytes === files[index].size)
  );
}

export function matchesSubmittedAnswer(
  question: StructuredQuestion | null,
  answer: PendingReplyAnswer,
  reply: LedgerEvent,
): boolean {
  const data = record(reply.data);
  if (!data || data.message_mode !== "send") return false;
  if (!question) return !("answer" in data) && "text" in answer && data.text === answer.text;
  const stored = record(data.answer);
  if (answer.v === 2) {
    const option = question.options.find((item) => item.id === answer.option_id);
    return (
      !!option &&
      stored?.v === 2 &&
      Object.keys(stored).every((key) => ["v", "option_id", "note"].includes(key)) &&
      stored.option_id === answer.option_id &&
      stored.note === answer.note &&
      data.text === choiceReceipt(option, answer.note)
    );
  }
  if (
    !stored ||
    stored.v !== 1 ||
    Object.keys(stored).some((key) => !["v", "option_id", "text"].includes(key))
  )
    return false;
  if ("option_id" in answer) {
    const option = question.options.find((item) => item.id === answer.option_id);
    return (
      !!option &&
      stored.option_id === answer.option_id &&
      stored.text == null &&
      data.text === `Selected ${option.id}: ${option.label}`
    );
  }
  return (
    stored.text === answer.text &&
    stored.option_id == null &&
    data.text === (question.options.length ? `Other: ${answer.text}` : answer.text)
  );
}

/** A local cross-group send stores "user" on its audit copy, not a request to answer here. */
export function userReplyRequestData(
  event: LedgerEvent,
  status?: LedgerEventStatusPayload,
): ChatMessageData | null {
  const data = (event.data ?? {}) as ChatMessageData;
  if (
    event.kind !== "chat.message" ||
    event.by === "user" ||
    (String(data.dst_group_id || "").trim() && !isConnectMessage(data)) ||
    projectMessageMode(data) !== "request_reply"
  )
    return null;
  const recipients = Array.isArray(data.to) ? data.to : [];
  return status?.user_request ||
    event._user_request ||
    recipients.some((to) => to === "user" || to === "@user")
    ? data
    : null;
}

/** The visible card and its draft must agree when a reply precedes a delayed status read. */
export function withLiveReplyStatus(
  ev: LedgerEvent,
  liveStatus?: LedgerEventStatusPayload | null,
): LedgerEvent {
  if (liveStatus === undefined) return ev;
  if (
    !liveStatus &&
    ev._user_request &&
    ((ev._user_request.reply_event_id && ev._obligation_status?.user?.replied) ||
      ev._obligation_status?.user?.cancelled)
  )
    return ev;
  return {
    ...ev,
    _user_request: liveStatus
      ? mergeUserRequestStatus(
          liveStatus.user_request,
          liveStatus.obligation_status,
          ev._user_request,
        )
      : undefined,
    _obligation_status: liveStatus?.obligation_status
      ? mergeObligationStatus(liveStatus.obligation_status, ev._obligation_status)
      : undefined,
  };
}

/** Only the daemon's obligation and requester status can authorize a card. */
export function pendingReplyView(
  event: LedgerEvent,
  status?: LedgerEventStatusPayload,
): ReplyView | null {
  const data = userReplyRequestData(event, status);
  if (!data) return null;
  const metadata = status?.user_request ?? event._user_request;
  const obligation = status?.obligation_status?.user ?? event._obligation_status?.user;
  if (
    !metadata ||
    !obligation ||
    obligation.reply_requested !== true ||
    typeof obligation.replied !== "boolean" ||
    typeof obligation.cancelled !== "boolean" ||
    (obligation.replied && obligation.cancelled)
  )
    return { state: "unknown", question: null };

  const question = metadata.question === "valid" ? parseQuestion(data.question) : null;
  if (
    (metadata.question === "valid" && !question) ||
    !["valid", "none", "unavailable"].includes(metadata.question) ||
    (metadata.question === "none" && data.question != null)
  )
    return { state: "unknown", question: null };
  if (obligation.replied) return { state: "answered", question };
  if (obligation.cancelled) {
    const cancelReason =
      typeof metadata.cancel_reason === "string" && metadata.cancel_reason.trim()
        ? metadata.cancel_reason.trim()
        : undefined;
    return cancelReason
      ? { state: "withdrawn", question, cancelReason }
      : { state: "withdrawn", question };
  }
  switch (metadata.requester) {
    case "available":
      return { state: "pending", question };
    case "unavailable":
    case "unsupported":
      return { state: metadata.requester, question };
    case "unknown":
      return { state: "requesterUnknown", question };
    default:
      return { state: "unknown", question: null };
  }
}
