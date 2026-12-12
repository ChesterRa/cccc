// What a voice call reports to the page that holds it: what was handed to whom, who replied
// about what, and switches of the agent the call talks to. These arrive only on the call's own
// event stream. Messages themselves stay in their Groups; entries only point at them.
import type { VoiceTargetView } from "../../services/api/codexVoice";
import { normalizeVoiceTarget } from "../../stores/useVoiceTargetStore";

/** recorded: a member's Group recorded the message; accepted: Chet took the request. */
export type VoiceSendState = "recorded" | "accepted" | "rejected" | "unconfirmed";

export type VoiceMessageRef = { groupId: string; eventId: string };

export type VoiceSendRecipient = {
  name: string;
  /** The member's Group, so namesakes in two Groups read apart on the same line. */
  groupTitle?: string;
  state: VoiceSendState;
  /** What the recipient was asked, as the host recorded it. */
  asked: string;
  /** The recorded message, for a "recorded" result only. */
  message?: VoiceMessageRef;
  /** The host's code for a request that was not recorded. */
  reason?: string;
};

const CHET_TERMINAL_STATUSES = ["failed", "cancelled", "not_started", "completed_empty"] as const;
type ChetTerminalStatus = (typeof CHET_TERMINAL_STATUSES)[number];

export type VoiceCallLogEntry =
  | {
      kind: "outcome";
      recipients: VoiceSendRecipient[];
      reason?: string;
      /** The confirmed switch a refusal is tied to, for a sentence spoken across it. */
      revision?: number;
    }
  | { kind: "reply"; source: VoiceTargetView; topic: string; message?: VoiceMessageRef }
  | { kind: "chet_terminal"; status: ChetTerminalStatus; topic: string }
  | { kind: "switched"; target: VoiceTargetView }
  | { kind: "switch_failed"; target: VoiceTargetView; reason: string }
  /** The user was speaking when a switch was confirmed; whatever they said may not be handed off. */
  | { kind: "switch_notice"; revision: number };

/** The host's code for a sentence spoken across a confirmed switch. */
export const TURN_SPANS_SWITCH = "turn_spans_switch";

/** The host's code for a request whose recording it could not confirm: unknown, not unsent. */
export const RELAY_RESULT_UNKNOWN = "relay_result_unknown";

/** How many recent entries a call keeps on screen. */
export const VOICE_CALL_LOG_LIMIT = 8;

const STATES: readonly VoiceSendState[] = ["recorded", "accepted", "rejected", "unconfirmed"];
const MAX_TEXT = 500;
// What was sent stays whole up to the host's own limit: a request's last sentence often carries
// its limits. 32 KiB of UTF-8 never exceeds this many UTF-16 units.
const MAX_ASKED = 32 * 1024;

function text(value: unknown, max = MAX_TEXT): string {
  return typeof value === "string" ? value.trim().slice(0, max) : "";
}

/** A host reason code, or nothing when it is not one. */
function code(value: unknown): string {
  if (typeof value !== "string") return "";
  const normalized = value.trim().toLowerCase();
  return /^[a-z][a-z0-9_]{0,63}$/.test(normalized) ? normalized : "";
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : null;
}

function revisionOf(value: unknown): number | undefined {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : undefined;
}

function messageRef(groupId: unknown, eventId: unknown): VoiceMessageRef | undefined {
  const group = text(groupId);
  const event = text(eventId);
  return group && event ? { groupId: group, eventId: event } : undefined;
}

export function parseVoiceSendOutcome(message: Record<string, unknown>): VoiceCallLogEntry | null {
  const recipients = (Array.isArray(message.recipients) ? message.recipients : []).flatMap(
    (item): VoiceSendRecipient[] => {
      const entry = record(item);
      if (!entry) return [];
      const name = text(entry.name);
      const state = STATES.find((candidate) => candidate === entry.state);
      if (!name || !state) return [];
      const ref = state === "recorded" ? messageRef(entry.group_id, entry.event_id) : undefined;
      const groupTitle = text(entry.group_title);
      const reason = state === "rejected" || state === "unconfirmed" ? code(entry.reason) : "";
      return [
        {
          name,
          ...(groupTitle ? { groupTitle } : {}),
          state,
          asked: text(entry.asked, MAX_ASKED),
          ...(ref ? { message: ref } : {}),
          ...(reason ? { reason } : {}),
        },
      ];
    },
  );
  const reason = code(message.reason);
  if (recipients.length === 0 && !reason) return null;
  const revision = revisionOf(message.target_revision);
  return {
    kind: "outcome",
    recipients,
    ...(reason ? { reason } : {}),
    ...(revision !== undefined ? { revision } : {}),
  };
}

/** A sentence spoken while a switch was confirmed: the call notes it once for that switch. */
export function parseSwitchNotice(message: Record<string, unknown>): VoiceCallLogEntry | null {
  const revision = revisionOf(message.target_revision);
  if (code(message.reason) !== TURN_SPANS_SWITCH || revision === undefined) return null;
  return { kind: "switch_notice", revision };
}

/** A reply to a request from this call; the id lets a call show each reply once. */
export function parseVoiceReply(
  message: Record<string, unknown>,
): { id: string; entry: VoiceCallLogEntry } | null {
  const id = text(message.reply_id);
  // A source that is neither Chet nor a complete member is not shown as Chet's reply.
  const target = parseTargetView(message.source);
  if (!id || !target) return null;
  if (message.chet_status !== undefined) {
    const status = CHET_TERMINAL_STATUSES.find((state) => state === message.chet_status);
    return target.kind === "chet" && status
      ? { id, entry: { kind: "chet_terminal", status, topic: text(message.topic) } }
      : null;
  }
  const ref = record(message.message);
  const link = ref ? messageRef(ref.group_id, ref.event_id) : undefined;
  return {
    id,
    entry: {
      kind: "reply",
      source: target,
      topic: text(message.topic),
      ...(link ? { message: link } : {}),
    },
  };
}

/** A target as the host names it: Chet, or a complete member. Anything else is not one. */
export function parseTargetView(value: unknown): VoiceTargetView | null {
  const raw = record(value);
  if (!raw || (raw.kind !== "chet" && raw.kind !== "member")) return null;
  const target = normalizeVoiceTarget(raw);
  if (raw.kind === "member" && target.kind !== "member") return null;
  const name = text(raw.name);
  return name ? { ...target, name } : target;
}

/** A confirmed target and its revision, from a target change or a call snapshot. */
export function parseConfirmedTarget(
  value: unknown,
  revision: unknown,
): { target: VoiceTargetView; revision: number } | null {
  const confirmed = revisionOf(revision);
  if (confirmed === undefined) return null;
  const target = parseTargetView(value);
  return target ? { target, revision: confirmed } : null;
}

export function appendVoiceCallLog(
  log: readonly VoiceCallLogEntry[],
  entry: VoiceCallLogEntry,
): VoiceCallLogEntry[] {
  const refused = (shown: VoiceCallLogEntry, revision: number) =>
    shown.kind === "outcome" && shown.revision === revision && shown.reason === TURN_SPANS_SWITCH;
  // One note per switch, and none once the host has refused that sentence outright.
  if (
    entry.kind === "switch_notice" &&
    log.some(
      (shown) =>
        (shown.kind === "switch_notice" && shown.revision === entry.revision) ||
        refused(shown, entry.revision),
    )
  )
    return [...log];
  // The refusal is the clearer word: it takes the note's place rather than adding a line.
  if (entry.kind === "outcome" && entry.revision !== undefined && refused(entry, entry.revision)) {
    const at = log.findIndex(
      (shown) => shown.kind === "switch_notice" && shown.revision === entry.revision,
    );
    if (at >= 0) return [...log.slice(0, at), entry, ...log.slice(at + 1)];
  }
  return [...log, entry].slice(-VOICE_CALL_LOG_LIMIT);
}
