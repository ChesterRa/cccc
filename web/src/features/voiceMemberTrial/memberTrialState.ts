import type { LedgerEvent } from "../../types";
import type { MemberVoiceSpeechEvent } from "../codexVoice/codexVoiceSession";

/** A member the trial can address, as the visible actor list identifies it. */
export type TrialMember = { id: string; title: string; generation: string };

/** Why the open draft needs the user to pick its recipient before it can be sent. */
export type TrialChoice =
  | "no_target" // nobody was selected when the segment began
  | "unseen" // its final arrived with no earlier sign of the turn
  | "switched"; // the user changed the member while the segment was in flight

/** One finished segment the user may send: the provider's final transcript of one turn. */
export type TrialDraft = {
  turnId: string;
  text: string;
  recipient: TrialMember | null;
  choose: TrialChoice | null;
};

/** The recipient's delivery state as the recipients dialog reads it (accepted carries evidence). */
export type TrialDelivery =
  | "none"
  | "queued"
  | "accepted"
  | "channel_accepted"
  | "terminal_written"
  | "failed"
  | "uncertain";

/** One confirmed segment, reported from the Group's own records. */
export type TrialReceipt = {
  clientId: string;
  groupId: string;
  recipient: TrialMember;
  text: string;
  /** submitting: no answer yet; unknown: the answer was lost, so the record decides. */
  submit: "submitting" | "submitted" | "unknown" | "failed";
  eventId: string | null;
  delivery: TrialDelivery;
  replied: boolean;
};

/** A segment that cannot be confirmed here. Its text, when there is one, stays readable and
 *  selectable so the user can copy it into chat. */
export type TrialNote = {
  turnId: string | null;
  reason: "no_id" | "too_long" | "busy";
  text?: string;
};

type Attribution = { target: TrialMember | null; switched: boolean };

export type TrialState = {
  generation: string | null;
  /** The local Group the trial started in; confirmations only while it is the one shown. */
  groupId: string | null;
  away: boolean;
  target: TrialMember | null;
  /** Turns heard but not finished, with the member current when each was first heard. */
  inFlight: Record<string, Attribution>;
  /** A turn heard before its id arrived: Codex can send id-less fragments first. */
  anonymous: Attribution | null;
  /** Turn ids already offered or noted in this call, so a repeated final is not offered twice. */
  seen: string[];
  draft: TrialDraft | null;
  receipts: TrialReceipt[];
  notes: TrialNote[];
};

export const EMPTY_TRIAL: TrialState = {
  generation: null,
  groupId: null,
  away: false,
  target: null,
  inFlight: {},
  anonymous: null,
  seen: [],
  draft: null,
  receipts: [],
  notes: [],
};

const MAX_NOTES = 20;

export type TrialAction =
  | { type: "begin"; generation: string; groupId: string }
  | { type: "end" }
  | { type: "visible"; groupId: string | null }
  | { type: "target"; member: TrialMember | null }
  | { type: "speech"; event: MemberVoiceSpeechEvent }
  | { type: "choose"; member: TrialMember }
  | { type: "cancel" }
  | { type: "confirm"; clientId: string }
  | { type: "sent"; clientId: string; eventId: string }
  | { type: "send_failed"; clientId: string; unknown: boolean }
  | { type: "recorded"; clientId: string; eventId: string }
  | { type: "delivery"; eventId: string; recipientId: string; delivery: TrialDelivery }
  | { type: "replied"; eventId: string; recipientId: string };

/** Unconfirmed segments belong to one call and one shown Group; confirmed ones stay as facts. */
function dropUnconfirmed(state: TrialState): TrialState {
  return { ...state, inFlight: {}, anonymous: null, draft: null };
}

function note(state: TrialState, entry: TrialNote): TrialNote[] {
  return [entry, ...state.notes].slice(0, MAX_NOTES);
}

function updateReceipt(
  state: TrialState,
  match: (receipt: TrialReceipt) => boolean,
  patch: (receipt: TrialReceipt) => TrialReceipt,
): TrialState {
  let changed = false;
  const receipts = state.receipts.map((receipt) => {
    if (!match(receipt)) return receipt;
    const next = patch(receipt);
    if (next !== receipt) changed = true;
    return next;
  });
  return changed ? { ...state, receipts } : state;
}

function speech(state: TrialState, event: MemberVoiceSpeechEvent): TrialState {
  if (!state.generation || event.generation !== state.generation || state.away) return state;
  const turnId = event.turnId;
  // A turn that already ended changes nothing, whatever arrives for it late.
  if (turnId && state.seen.includes(turnId)) return state;
  if (event.phase !== "final") {
    if (!turnId) {
      // Codex sends a known turn's transcript without its id; Grok marks a new utterance with
      // an id-less start. Only a new utterance, or a fragment of nothing known, opens a segment.
      const ofKnownTurn = event.phase === "partial" && Object.keys(state.inFlight).length > 0;
      return state.anonymous || ofKnownTurn
        ? state
        : { ...state, anonymous: { target: state.target, switched: false } };
    }
    if (state.inFlight[turnId]) return state;
    // The id-less fragment heard first is this turn: it keeps the member current then.
    const first = state.anonymous ?? { target: state.target, switched: false };
    return { ...state, inFlight: { ...state.inFlight, [turnId]: first }, anonymous: null };
  }

  if (!turnId) {
    // Only Codex ends a turn without an id, and it has one user turn open at a time.
    const ended = { ...state, inFlight: {}, anonymous: null };
    if (event.text !== null && !event.text.trim()) return ended;
    const entry: TrialNote =
      event.text === null
        ? { turnId: null, reason: "too_long" }
        : { turnId: null, reason: "no_id", text: event.text };
    return { ...ended, notes: note(ended, entry) };
  }

  // A final ends its turn whatever happens to its text.
  const inFlight = { ...state.inFlight };
  const heard = inFlight[turnId];
  delete inFlight[turnId];
  const attribution = heard ?? state.anonymous;
  const settled = {
    ...state,
    inFlight,
    anonymous: heard ? state.anonymous : null,
    seen: [...state.seen, turnId],
  };
  if (event.text === null) {
    return { ...settled, notes: note(settled, { turnId, reason: "too_long" }) };
  }
  if (!event.text.trim()) return settled;
  if (settled.draft) {
    return { ...settled, notes: note(settled, { turnId, reason: "busy", text: event.text }) };
  }
  const choose: TrialChoice | null = !attribution
    ? "unseen"
    : attribution.switched
      ? "switched"
      : attribution.target
        ? null
        : "no_target";
  return {
    ...settled,
    draft: { turnId, text: event.text, recipient: choose ? null : attribution!.target, choose },
  };
}

// Delivery only moves forward: an older record must not undo evidence already shown.
const DELIVERY_RANK: Record<TrialDelivery, number> = {
  none: 0,
  queued: 1,
  accepted: 2,
  uncertain: 2,
  failed: 2,
  channel_accepted: 3,
  terminal_written: 3,
};

export function memberTrialReducer(state: TrialState, action: TrialAction): TrialState {
  switch (action.type) {
    case "begin":
      // Each call starts clean; what an earlier call sent stays in the Group.
      return { ...EMPTY_TRIAL, generation: action.generation, groupId: action.groupId };
    case "end":
      return EMPTY_TRIAL;
    case "visible": {
      const away = !!state.groupId && action.groupId !== state.groupId;
      if (away === state.away) return state;
      // Leaving retires what was heard; coming back starts from the next segment.
      return away ? { ...dropUnconfirmed(state), away } : { ...state, away };
    }
    case "target": {
      const mark = (entry: Attribution): Attribution => ({ ...entry, switched: true });
      const changed = (action.member?.id ?? null) !== (state.target?.id ?? null);
      if (!changed) return { ...state, target: action.member };
      const inFlight = Object.fromEntries(
        Object.entries(state.inFlight).map(([id, entry]) => [id, mark(entry)]),
      );
      return {
        ...state,
        target: action.member,
        inFlight,
        anonymous: state.anonymous ? mark(state.anonymous) : null,
      };
    }
    case "speech":
      return speech(state, action.event);
    case "choose":
      return state.draft
        ? { ...state, draft: { ...state.draft, recipient: action.member, choose: null } }
        : state;
    case "cancel":
      return state.draft ? { ...state, draft: null } : state;
    case "confirm": {
      const draft = state.draft;
      // A second click finds no draft: one confirmation is one request.
      if (!draft || !draft.recipient || !state.groupId || state.away || !state.generation) {
        return state;
      }
      const receipt: TrialReceipt = {
        clientId: action.clientId,
        groupId: state.groupId,
        recipient: draft.recipient,
        text: draft.text,
        submit: "submitting",
        eventId: null,
        delivery: "none",
        replied: false,
      };
      return { ...state, draft: null, receipts: [receipt, ...state.receipts] };
    }
    case "sent":
    case "recorded":
      return updateReceipt(
        state,
        (receipt) => receipt.clientId === action.clientId,
        (receipt) =>
          receipt.submit === "submitted" && receipt.eventId === action.eventId
            ? receipt
            : { ...receipt, submit: "submitted", eventId: action.eventId },
      );
    case "send_failed":
      return updateReceipt(
        state,
        // A record that already arrived outranks a lost or late answer.
        (receipt) => receipt.clientId === action.clientId && receipt.submit === "submitting",
        (receipt) => ({ ...receipt, submit: action.unknown ? "unknown" : "failed" }),
      );
    case "delivery":
      return updateReceipt(
        state,
        (receipt) =>
          receipt.eventId === action.eventId && receipt.recipient.id === action.recipientId,
        (receipt) =>
          receipt.delivery === action.delivery ||
          DELIVERY_RANK[action.delivery] < DELIVERY_RANK[receipt.delivery]
            ? receipt
            : { ...receipt, delivery: action.delivery },
      );
    case "replied":
      return updateReceipt(
        state,
        (receipt) =>
          receipt.eventId === action.eventId && receipt.recipient.id === action.recipientId,
        (receipt) => (receipt.replied ? receipt : { ...receipt, replied: true }),
      );
  }
}

/** The one status sentence read aloud for a receipt; the component supplies the wording. */
export type TrialStatusKey =
  | "submitted"
  | "channel"
  | "terminal"
  | "replied"
  | "unknown"
  | "failed"
  | "deliveryUnconfirmed"
  | "deliveryFailed";

export function receiptStatusKey(receipt: TrialReceipt): TrialStatusKey {
  if (receipt.submit === "failed") return "failed";
  if (receipt.submit !== "submitted") return "unknown";
  if (receipt.replied) return "replied";
  switch (receipt.delivery) {
    case "channel_accepted":
      return "channel";
    case "terminal_written":
      return "terminal";
    case "failed":
      return "deliveryFailed";
    case "uncertain":
      return "deliveryUnconfirmed";
    default:
      return "submitted";
  }
}

/** Map a recipient's obligation status on a recorded message to the trial's delivery fact. */
export function deliveryFromObligation(
  entry: { delivery_state?: unknown; delivery_evidence?: unknown } | null | undefined,
): TrialDelivery {
  const state = String(entry?.delivery_state || "");
  const evidence = String(entry?.delivery_evidence || "");
  if (state === "accepted") {
    if (evidence === "channel_accepted") return "channel_accepted";
    if (evidence === "terminal_written") return "terminal_written";
    // Accepted without named evidence: report no more than "submitted".
    return "accepted";
  }
  if (state === "claimed") return "queued";
  if (state === "ambiguous") return "uncertain";
  if (state === "failed") return "failed";
  return "none";
}

/**
 * Whether a recorded message is exactly the one this receipt sent: the same Group, by the
 * user, with its request key, its text and its single recipient. The send answer, the Group
 * stream and the read-back all settle through this one check.
 */
export function matchesReceipt(
  event: LedgerEvent | null | undefined,
  receipt: TrialReceipt,
): boolean {
  if (!event || event.kind !== "chat.message" || event.by !== "user") return false;
  if (event.group_id && event.group_id !== receipt.groupId) return false;
  const data = (event.data || {}) as { client_id?: unknown; text?: unknown; to?: unknown };
  if (data.client_id !== receipt.clientId) return false;
  if (String(data.text ?? "").trim() !== receipt.text.trim()) return false;
  const to = Array.isArray(data.to) ? data.to.map(String) : [];
  return to.length === 1 && to[0] === receipt.recipient.id;
}
