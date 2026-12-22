import type { Actor, ChatMessageData, GroupSettings, LedgerEvent, ReplyTarget } from "../types";
import { isConnectMessage, isCrossInstanceInboundMessage } from "./crossInstanceMessages";
import { CHET_NAME, CHET_PRINCIPAL, isChetAnswer, isChetMessage } from "./chetIdentity";

type ReplyComposerState = { destGroupId: string; toText: string; replyTarget: ReplyTarget };

export function isEphemeralMessageEventId(eventId: string): boolean {
  const rawId = String(eventId || "").trim();
  if (!rawId) return true;
  return (
    rawId.startsWith("stream:") ||
    rawId.startsWith("pending:") ||
    rawId.startsWith("local:") ||
    rawId.startsWith("local_")
  );
}

export function getReplyEventId(event: LedgerEvent): string {
  if (!event || event.kind !== "chat.message") return "";

  const rawId = String(event.id || "").trim();
  const data =
    event.data && typeof event.data === "object"
      ? (event.data as ChatMessageData & { pending_event_id?: unknown })
      : null;
  const pendingEventId =
    data && typeof data.pending_event_id === "string"
      ? String(data.pending_event_id || "").trim()
      : "";

  if (
    event._retired_bridge ||
    (!isConnectMessage(data) &&
      (isCrossInstanceInboundMessage(event.by, data) ||
        data?.source_platform === "group_bridge_session"))
  )
    return "";
  if (pendingEventId) return pendingEventId;
  if (isEphemeralMessageEventId(rawId)) return "";
  return rawId;
}

// Counted in whole characters, as the daemon does: a cut through an emoji leaves half a
// character, and a request carrying one is refused.
function quotePreview(text: string): string {
  const characters = Array.from(text);
  return characters.length > 100 ? `${characters.slice(0, 100).join("")}...` : text;
}

export function buildReplyComposerState(
  event: LedgerEvent,
  selectedGroupId: string,
  actors: Actor[],
  groupSettings: GroupSettings | null | undefined,
  /** The selected Group's generation, which a message Chet wrote in it carries. */
  groupGeneration = "",
): ReplyComposerState | null {
  const replyEventId = getReplyEventId(event);
  if (!replyEventId) return null;

  const data =
    event.data && typeof event.data === "object" ? (event.data as ChatMessageData) : null;
  // The quote is the answered message's own text, never the text that message quotes.
  const messageText = data && typeof data.text === "string" ? String(data.text) : "";
  const by = String(event.by || "").trim();
  // The daemon resolves a Connect reply from the local canonical event. Remote
  // IDs must never be interpreted in this instance's Group namespace.
  if (isConnectMessage(data)) {
    return {
      destGroupId: selectedGroupId,
      toText: "",
      replyTarget: {
        eventId: replyEventId,
        connectInstanceId: data?.src_instance_id || data?.dst_instance_id,
        by: data?.sender_title || by,
        text: quotePreview(messageText),
      },
    };
  }
  const destination = typeof data?.dst_group_id === "string" ? data.dst_group_id.trim() : "";
  const source = typeof data?.src_group_id === "string" ? data.src_group_id.trim() : "";
  // Migrated deliveries have a transport ID and an unqualified sender. A
  // manual forward also names its source, but is a new local message.
  const qualified = !!source && by.startsWith(`${source}::`);
  const incoming =
    qualified ||
    (!!source &&
      !!data?.src_event_id &&
      data.client_id === `cross_group:${data.src_event_id}:${selectedGroupId}`);
  const groupId = destination || (incoming ? source : "");
  if (groupId) {
    if (groupId === selectedGroupId || (incoming && (!data?.src_event_id || destination)))
      return null;
    // A source record's local audit audience (user) is not the destination.
    // Never invent a Foreman for an unresolved thread.
    const audience = incoming
      ? [qualified ? by.slice(groupId.length + 2) : by]
      : (data?.dst_to ?? data?.to);
    if (!Array.isArray(audience) || !audience.length) return null;
    const to = audience.map((id) => (typeof id === "string" ? id.trim() : ""));
    if (
      to.some((id) => !id || id.includes("::")) ||
      (!incoming && !data?.dst_to && to.some((id) => id === "user" || id === "@user"))
    )
      return null;
    const body =
      messageText.trim() || data?.attachments?.find((file) => file.title?.trim())?.title || "";
    return {
      // The editable audience stays local. Only the quoted thread determines this reply.
      destGroupId: selectedGroupId,
      toText: "",
      replyTarget: {
        eventId: replyEventId,
        by,
        text: quotePreview(body),
        crossGroup: { groupId, to, direction: incoming ? "incoming" : "outgoing" },
      },
    };
  }
  const authorIsActor =
    by && by !== "user" && actors.some((actor) => String(actor.id || "") === by);
  // Keep a departed sender as an explicit, unavailable recipient. Falling
  // back to the original audience could send a reply to someone else.
  const authorIsUnavailableActor =
    by && by !== "user" && by !== "system" && !by.startsWith("svc:") && !authorIsActor;
  const originalTo = Array.isArray(data?.to)
    ? data.to.map((token: string) => String(token || "").trim()).filter(Boolean)
    : [];
  const policy = groupSettings?.default_send_to || "foreman";
  // Replies to an ordinary Chet message use the daemon's service route. The
  // user can correct a delegated answer in the same thread with its requester.
  const currentChet = isChetMessage(event, groupGeneration);
  const correctsAnswer = currentChet && isChetAnswer(event);
  const defaultTo = correctsAnswer
    ? originalTo
    : by === CHET_PRINCIPAL
      ? []
      : authorIsActor || authorIsUnavailableActor
        ? [by]
        : originalTo.length > 0
          ? originalTo
          : policy === "foreman"
            ? ["@foreman"]
            : [];
  // Named Chet only where the message row names it; otherwise the bare principal shows.
  const replyBy = currentChet
    ? CHET_NAME
    : by === "user" && defaultTo.length > 0
      ? defaultTo.join(", ")
      : String(event.by || "unknown");

  return {
    destGroupId: String(selectedGroupId || "").trim(),
    toText: defaultTo.join(", "),
    replyTarget: {
      eventId: replyEventId,
      by: replyBy,
      text: quotePreview(messageText),
      ...(by === CHET_PRINCIPAL && !correctsAnswer ? { toChet: true } : {}),
    },
  };
}
